//! Typed 403 Forbidden lifecycle (`RouterProvider::on_forbidden`, `Tabs::on_forbidden`,
//! `Outlet::forbidden`, `SwitchTab`, `PopToRoot`, `handle_popstate`, cold-load 403 with
//! single guard evaluation) and cross-origin URL validation security tests.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_router::{
    define_routes, is_safe_external_url, is_same_origin, sanitize_external_url,
    use_forbidden_route, use_router, use_tab_navigator, GuardDecision, MemoryHistoryBackend,
    NavigationError, Outlet, RouterProvider, TabRouterState, TabSpec, Tabs, WebHistoryAdapter,
};
use nativeview_test_support::text::live_texts;
use nativeview_view::{LazyChildren, Node, ReactiveSurface, Text};

define_routes! {
    enum AuthRoute {
        #[route("/")]
        Home,
        #[route("/admin")]
        Admin,
        #[route("/settings")]
        Settings,
    }
}

#[test]
fn forbidden_403_guard_triggers_fallback_clears_and_handles_cold_load_once() {
    let nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&nav_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let capture = Rc::clone(&capture);
        RouterProvider::new(AuthRoute::Home, move |route| {
            if capture.borrow().is_none() {
                *capture.borrow_mut() = Some(use_router::<AuthRoute>());
            }
            Text(format!("PAGE:{route:?}"))
        })
        .with_guard_fn(|ctx| {
            if *ctx.to == AuthRoute::Admin {
                GuardDecision::Forbidden
            } else {
                GuardDecision::Allow
            }
        })
        .on_forbidden(|denied| Text(format!("403:{denied:?}")))
        .child(LazyChildren::new(|| {
            let denied = use_forbidden_route::<AuthRoute>();
            Node::new()
                .child(Text(move || format!("HOOK:{:?}", denied.get())))
                .child(Outlet::new())
        }))
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().expect("nav");

    let texts = live_texts(surface.store());
    assert!(texts.contains(&"PAGE:Home".to_owned()));
    assert!(texts.contains(&"HOOK:None".to_owned()));

    // Pushing Admin returns NavigationError::Forbidden and renders 403 fallback.
    surface.run_in_runtime(|| {
        assert_eq!(nav.push(AuthRoute::Admin), Err(NavigationError::Forbidden));
        assert!(nav.is_forbidden());
        assert_eq!(nav.forbidden_route(), Some(AuthRoute::Admin));
        assert_eq!(nav.current_route(), AuthRoute::Home);
    });
    let _ = surface.reconcile(FrameId(2));
    let texts = live_texts(surface.store());
    assert!(texts.contains(&"403:Admin".to_owned()), "{texts:?}");
    assert!(texts.contains(&"HOOK:Some(Admin)".to_owned()), "{texts:?}");

    // Clearing forbidden restores Home without losing stack state.
    surface.run_in_runtime(|| nav.clear_forbidden());
    let _ = surface.reconcile(FrameId(3));
    assert!(!live_texts(surface.store()).contains(&"403:Admin".to_owned()));

    // Triggering 403 again, then pushing an allowed route auto-clears 403.
    surface.run_in_runtime(|| {
        assert_eq!(nav.push(AuthRoute::Admin), Err(NavigationError::Forbidden));
        nav.push(AuthRoute::Settings).unwrap();
        assert!(!nav.is_forbidden());
    });
    let _ = surface.reconcile(FrameId(4));
    assert!(live_texts(surface.store()).contains(&"PAGE:Settings".to_owned()));

    // Cold-load 403 on history-backed RouterProvider evaluates the guard EXACTLY ONCE!
    let guard_calls = Arc::new(AtomicUsize::new(0));
    let calls_ref = Arc::clone(&guard_calls);
    let mut cold = ReactiveSurface::new(SurfaceId::new(2, 0), move || {
        let calls = Arc::clone(&calls_ref);
        let hist = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/admin"));
        RouterProvider::new(AuthRoute::Home, |r| Text(format!("PAGE:{r:?}")))
            .with_history(hist)
            .with_guard_fn(move |ctx| {
                calls.fetch_add(1, Ordering::SeqCst);
                if *ctx.to == AuthRoute::Admin {
                    GuardDecision::Forbidden
                } else {
                    GuardDecision::Allow
                }
            })
            .child(Outlet::forbidden(|denied: &AuthRoute| {
                Text(format!("OUTLET_403:{denied:?}"))
            }))
    });
    let _ = cold.reconcile(FrameId(1));
    assert_eq!(
        guard_calls.load(Ordering::SeqCst),
        1,
        "cold-load 403 must evaluate guard exactly once, not twice"
    );
    assert!(live_texts(cold.store()).contains(&"OUTLET_403:Admin".to_owned()));
}

#[test]
fn forbidden_403_lifecycle_covers_switch_tab_pop_to_root_popstate_and_tabs_cold_load() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Tab {
        Home,
        Admin,
    }

    // 1. Tabs: SwitchTab to forbidden tab & PopToRoot to forbidden root activate Tabs::on_forbidden.
    let block_home = Arc::new(AtomicUsize::new(0));
    let block_home_ref = Arc::clone(&block_home);
    let tab_nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&tab_nav_slot);
    let tabs_state = TabRouterState::with_specs(
        vec![
            TabSpec::new(Tab::Home, "home", AuthRoute::Home),
            TabSpec::new(Tab::Admin, "admin", AuthRoute::Admin),
        ],
        Tab::Home,
    )
    .unwrap();
    let mut surface = ReactiveSurface::new(SurfaceId::new(5, 0), move || {
        let capture = Rc::clone(&capture);
        let block_home = Arc::clone(&block_home_ref);
        Tabs::with_state(tabs_state, move |r| {
            if capture.borrow().is_none() {
                *capture.borrow_mut() = Some(use_tab_navigator::<Tab, AuthRoute>());
            }
            Text(format!("TAB_PAGE:{r:?}"))
        })
        .with_guard_fn(move |ctx| {
            if *ctx.to == AuthRoute::Admin
                || (*ctx.to == AuthRoute::Home && block_home.load(Ordering::SeqCst) != 0)
            {
                GuardDecision::Forbidden
            } else {
                GuardDecision::Allow
            }
        })
        .on_forbidden(|denied| Text(format!("TAB_403:{denied:?}")))
    });
    let _ = surface.reconcile(FrameId(1));
    let tnav = tab_nav_slot.borrow().expect("tab nav");

    surface.run_in_runtime(|| {
        assert_eq!(tnav.select_tab(Tab::Admin), Err(NavigationError::Forbidden));
        assert_eq!(tnav.forbidden_route(), Some(AuthRoute::Admin));
    });
    let _ = surface.reconcile(FrameId(2));
    assert!(live_texts(surface.store()).contains(&"TAB_403:Admin".to_owned()));

    // Push Settings, then lock Home and call pop_to_root() -> sets forbidden to Home.
    surface.run_in_runtime(|| {
        tnav.push(AuthRoute::Settings).unwrap();
        block_home.store(1, Ordering::SeqCst);
        assert_eq!(tnav.pop_to_root(), Err(NavigationError::Forbidden));
        assert_eq!(tnav.forbidden_route(), Some(AuthRoute::Home));
    });
    let _ = surface.reconcile(FrameId(3));
    assert!(live_texts(surface.store()).contains(&"TAB_403:Home".to_owned()));

    // 2. Tabs::with_history cold-load on /admin propagates Forbidden into Tabs::on_forbidden.
    let cold_tabs = TabRouterState::with_specs(
        vec![
            TabSpec::new(Tab::Home, "home", AuthRoute::Home),
            TabSpec::new(Tab::Admin, "admin", AuthRoute::Admin),
        ],
        Tab::Home,
    )
    .unwrap();
    let mut cold_tab_surface = ReactiveSurface::new(SurfaceId::new(6, 0), move || {
        let hist = WebHistoryAdapter::new("/", MemoryHistoryBackend::new("/admin"));
        Tabs::with_state(cold_tabs, |r| Text(format!("TAB_PAGE:{r:?}")))
            .with_history(hist, |r| match r {
                AuthRoute::Admin => Tab::Admin,
                _ => Tab::Home,
            })
            .with_guard_fn(|ctx| {
                if *ctx.to == AuthRoute::Admin {
                    GuardDecision::Forbidden
                } else {
                    GuardDecision::Allow
                }
            })
            .on_forbidden(|denied| Text(format!("COLD_TAB_403:{denied:?}")))
    });
    let mut backend = HeadlessBackend::new();
    cold_tab_surface.commit_to(FrameId(1), &mut backend).unwrap();
    assert!(live_texts(cold_tab_surface.store()).contains(&"COLD_TAB_403:Admin".to_owned()));

    // 3. handle_popstate arriving at a now-forbidden entry activates 403 Forbidden!
    let forbid_admin = Arc::new(AtomicUsize::new(0));
    let forbid_ref = Arc::clone(&forbid_admin);
    let hist_backend = Rc::new(RefCell::new(MemoryHistoryBackend::new("/")));
    let hist_ref = Rc::clone(&hist_backend);
    struct SharedMemBackend(Rc<RefCell<MemoryHistoryBackend>>);
    impl nativeview_router::HistoryBackend for SharedMemBackend {
        fn current_href(&self) -> String { self.0.borrow().current_href() }
        fn current_state(&self) -> Option<nativeview_router::EntryState> { self.0.borrow().current_state() }
        fn push(&mut self, url: &str, state: &nativeview_router::EntryState) -> bool { self.0.borrow_mut().push(url, state) }
        fn replace(&mut self, url: &str, state: &nativeview_router::EntryState) { self.0.borrow_mut().replace(url, state) }
        fn go(&mut self, delta: isize) { nativeview_router::HistoryBackend::go(&mut *self.0.borrow_mut(), delta) }
        fn first_entry_id(&self) -> u64 { self.0.borrow().first_entry_id() }
        fn scroll_to_anchor(&mut self, id: &str) -> bool { self.0.borrow_mut().scroll_to_anchor(id) }
        fn scroll_to_top(&mut self) { self.0.borrow_mut().scroll_to_top() }
        fn origin(&self) -> Option<String> { self.0.borrow().origin() }
    }
    let pop_nav = Rc::new(RefCell::new(None));
    let pop_cap = Rc::clone(&pop_nav);
    let mut pop_surface = ReactiveSurface::new(SurfaceId::new(7, 0), move || {
        let cap = Rc::clone(&pop_cap);
        let flag = Arc::clone(&forbid_ref);
        let hist = WebHistoryAdapter::new("/", SharedMemBackend(Rc::clone(&hist_ref)));
        RouterProvider::new(AuthRoute::Home, move |r| {
            if cap.borrow().is_none() {
                *cap.borrow_mut() = Some(use_router::<AuthRoute>());
            }
            Text(format!("POP:{r:?}"))
        })
        .with_history(hist)
        .with_guard_fn(move |ctx| {
            if *ctx.to == AuthRoute::Admin && flag.load(Ordering::SeqCst) != 0 {
                GuardDecision::Forbidden
            } else {
                GuardDecision::Allow
            }
        })
        .on_forbidden(|denied| Text(format!("POP_403:{denied:?}")))
    });
    let _ = pop_surface.reconcile(FrameId(1));
    let pnav = pop_nav.borrow().expect("pop nav");
    pop_surface.run_in_runtime(|| {
        pnav.push(AuthRoute::Admin).unwrap();
        pnav.push(AuthRoute::Settings).unwrap();
        // Now revoke Admin access and hit browser Back (popstate -> /admin).
        forbid_admin.store(1, Ordering::SeqCst);
        hist_backend.borrow_mut().go_back();
        assert_eq!(pnav.handle_popstate(), None);
        assert_eq!(pnav.forbidden_route(), Some(AuthRoute::Admin));
    });
    let _ = pop_surface.reconcile(FrameId(2));
    assert!(live_texts(pop_surface.store()).contains(&"POP_403:Admin".to_owned()));
}

#[test]
fn safe_cross_origin_helpers_validate_origins_hosts_unicode_whitespace_and_control_chars() {
    let origin = "https://app.example.com";

    // is_same_origin valid & invalid cases
    assert!(is_same_origin("https://app.example.com/docs", origin));
    assert!(is_same_origin("https://APP.EXAMPLE.COM:443/docs", origin));
    assert!(is_same_origin("//app.example.com/docs", origin));
    assert!(is_same_origin("/docs/intro", origin));
    assert!(is_same_origin("?tab=1", origin));
    assert!(!is_same_origin("http://app.example.com/docs", origin));
    assert!(!is_same_origin("https://evil.example.com/docs", origin));
    assert!(!is_same_origin("https://app.example.com:8443/docs", origin));
    assert!(!is_same_origin("//evil.example.com/docs", origin));
    assert!(!is_same_origin("javascript:alert(1)", origin));
    assert!(!is_same_origin("vbscript:msgbox(1)", origin));
    assert!(!is_same_origin("data:text/html,<h1>x</h1>", origin));
    assert!(!is_same_origin("https://user:pass@app.example.com/", origin));
    assert!(!is_same_origin("https://app.example.com\\@evil.com", origin));

    // Control characters on UNTRIMMED input & Unicode whitespace must all be rejected!
    for bad in [
        "\r\nhttps://docs.nativeview.org/",
        "https://docs.nativeview.org/\r\n",
        "\thttps://docs.nativeview.org/",
        "https://docs.nativeview.org/\tpath",
        " https://docs.nativeview.org/",
        "https://docs.nativeview.org/ ",
        "https://docs.nativeview.org/a\u{00A0}b",
        "https://docs.nativeview.org/a\u{3000}b",
        "https://docs.nativeview.org/foo bar",
        "https://docs.nativeview.org/\nfoo",
    ] {
        assert!(!is_safe_external_url(bad), "must reject whitespace/control URL: {bad:?}");
        assert!(!is_same_origin(bad, origin), "is_same_origin must reject: {bad:?}");
        assert_eq!(sanitize_external_url(bad, Some(origin)), None, "sanitize must reject: {bad:?}");
    }

    // Strict host validation (reg-name & IPv6 literals)
    assert!(is_safe_external_url("https://docs.nativeview.org/guide"));
    assert!(is_safe_external_url("http://127.0.0.1:8080/status"));
    assert!(is_safe_external_url("https://[::1]:8443/health"));
    assert!(is_safe_external_url("http://[2001:db8::1]/"));
    for bad_host in [
        "https://",
        "https:///path",
        "https://:443/path",
        "https://user:pass@evil.com/",
        "https://a:b:c/",
        "https://evil%2ecom/",
        "https://evil\"com/",
        "https://evil'com/",
        "https://.evil.com/",
        "https://evil..com/",
        "https://-evil.com/",
        "https://[::1][::2]/",
        "https://[not-ipv6]/",
        "https://[::1%25eth0]/",
        "https://example.com:+443/",
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,hi",
        "blob:https://example.com/123",
        "file:///etc/passwd",
        "/relative/path",
    ] {
        assert!(!is_safe_external_url(bad_host), "must reject malformed/dangerous URL: {bad_host:?}");
    }

    assert_eq!(
        sanitize_external_url("//cdn.other.org/a", Some(origin)).as_deref(),
        Some("https://cdn.other.org/a")
    );
    assert_eq!(sanitize_external_url("https://app.example.com/a", Some(origin)), None);

    // WebHistoryAdapter + Navigator::open_external integration
    let mut adapter = WebHistoryAdapter::<AuthRoute, _>::new(
        "/",
        MemoryHistoryBackend::new("/").with_origin(origin),
    );
    assert!(adapter.is_same_origin("/settings"));
    assert!(adapter.is_same_origin("https://app.example.com/settings"));
    assert!(!adapter.is_same_origin("https://external.org/docs"));
    assert!(!adapter.is_same_origin("javascript:void(0)"));

    assert!(adapter.navigate_external("https://external.org/docs"));
    assert!(adapter.navigate_external("//cdn.external.org/asset"));
    assert!(!adapter.navigate_external("https://app.example.com/internal"));
    assert!(!adapter.navigate_external("/relative"));
    assert!(!adapter.navigate_external("javascript:alert(1)"));
    assert!(!adapter.navigate_external("vbscript:msgbox(1)"));
    assert!(!adapter.navigate_external("data:text/html,boom"));
    assert!(!adapter.navigate_external("\r\nhttps://external.org/docs"));
    assert_eq!(
        adapter.backend().external_navigations(),
        &[
            "https://external.org/docs".to_owned(),
            "https://cdn.external.org/asset".to_owned(),
        ]
    );

    let nav_slot = Rc::new(RefCell::new(None));
    let capture = Rc::clone(&nav_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::new(3, 0), move || {
        let capture = Rc::clone(&capture);
        let hist = WebHistoryAdapter::new(
            "/",
            MemoryHistoryBackend::new("/").with_origin(origin),
        );
        RouterProvider::new(AuthRoute::Home, move |r| {
            if capture.borrow().is_none() {
                *capture.borrow_mut() = Some(use_router::<AuthRoute>());
            }
            Text(format!("{r:?}"))
        })
        .with_history(hist)
    });
    let _ = surface.reconcile(FrameId(1));
    let nav = nav_slot.borrow().expect("nav");
    surface.run_in_runtime(|| {
        assert!(nav.open_external("https://other.example.org/help"));
        assert!(!nav.open_external("https://app.example.com/same"));
        assert!(!nav.open_external("javascript:alert(1)"));
        assert!(!nav.open_external("data:text/plain,bad"));
    });
}
