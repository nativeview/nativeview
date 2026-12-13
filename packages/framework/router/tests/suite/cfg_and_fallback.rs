//! Tests for `define_routes!` `#[cfg(...)]` attribute propagation and unmatched deep-link fallback.

#![deny(warnings)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_host_services::ServiceSlots;
use nativeview_linking::{LinkingService, MemoryLinking};
use nativeview_router::{
    define_routes, DeepLinkConfig, DeepLinkError, Routable, RouterProvider, UnmatchedDeepLink,
};
use nativeview_view::{ReactiveSurface, Text};

define_routes! {
    /// App route enum mixing `#[cfg(all())]` and `#[cfg(any())]` before and after `#[route(...)]`.
    pub enum ClipAwareRoute {
        #[route("/", title = "Home")]
        Home,

        /// Compiled-in variant with `#[cfg(all())]` BEFORE `#[route(...)]`.
        #[cfg(all())]
        #[route("/clip/:code", title = "Clip Item")]
        ClipItem {
            code: String,
            #[query]
            source: Option<String>,
        },

        /// Compiled-out unit variant with `#[cfg(any())]` BEFORE `#[route(...)]`.
        #[cfg(any())]
        #[route("/settings", title = "Settings")]
        Settings,

        /// Compiled-out struct variant with `#[cfg(any())]` AFTER `#[route(...)]`.
        #[route("/admin/:id", title = "Admin")]
        #[cfg(any())]
        Admin {
            id: u64,
            #[query("tab")]
            tab: Option<String>,
            #[fragment]
            section: Option<String>,
        },

        /// Fallback screen for full-app links opened inside an App Clip.
        #[route("/open-full-app", title = "Open in Full App")]
        #[cfg(all())]
        OpenInFullApp {
            #[query]
            url: String,
        },
    }
}

define_routes! {
    /// Enum where every variant is compiled out via `#[cfg(any())]` (must compile with zero warnings).
    #[allow(dead_code)]
    enum AllCompiledOutRoute {
        #[cfg(any())]
        #[route("/gone", title = "Gone")]
        Gone,
    }
}

#[test]
fn define_routes_propagates_cfg_before_and_after_route_attr() {
    assert_eq!(ClipAwareRoute::parse_uri("/"), Some(ClipAwareRoute::Home));
    assert_eq!(ClipAwareRoute::Home.to_path(), "/");
    assert_eq!(ClipAwareRoute::Home.title(), Some("Home"));
    assert_eq!(ClipAwareRoute::Home.route_pattern(), Some("/"));

    let parsed = ClipAwareRoute::parse_uri("/clip/abc?source=nfc").expect("compiled-in variant");
    assert_eq!(
        parsed,
        ClipAwareRoute::ClipItem {
            code: "abc".into(),
            source: Some("nfc".into()),
        }
    );
    assert_eq!(parsed.to_path(), "/clip/abc?source=nfc");
    assert_eq!(parsed.title(), Some("Clip Item"));
    assert_eq!(parsed.route_pattern(), Some("/clip/:code"));

    // Compiled-out `#[cfg(any())]` variants must not match any URI.
    assert_eq!(ClipAwareRoute::parse_uri("/settings"), None);
    assert_eq!(ClipAwareRoute::parse_uri("/admin/42?tab=users#top"), None);

    // All-compiled-out enum compiles cleanly and returns None for every URI.
    assert_eq!(AllCompiledOutRoute::parse_uri("/gone"), None);
}

#[test]
fn deep_link_config_match_uri_or_else_handles_matched_and_compiled_out_routes() {
    let cfg = DeepLinkConfig::new().with_universal_host("example.com");

    // Matched route never invokes fallback.
    let mut fallback_called = false;
    let matched = cfg.match_uri_or_else::<ClipAwareRoute>(
        "https://example.com/clip/qr42?source=qr",
        |_| {
            fallback_called = true;
            None
        },
    );
    assert!(!fallback_called);
    assert_eq!(
        matched,
        Some(ClipAwareRoute::ClipItem {
            code: "qr42".into(),
            source: Some("qr".into()),
        })
    );

    // Compiled-out route `/admin/99` falls through to `on_unmatched` with `UnmatchedRoute`.
    let mut seen: Option<UnmatchedDeepLink> = None;
    let fallback = cfg.match_uri_or_else::<ClipAwareRoute>(
        "https://example.com/admin/99?tab=billing",
        |unmatched| {
            seen = Some(unmatched.clone());
            unmatched.unmatched_path().map(|_| ClipAwareRoute::OpenInFullApp {
                url: unmatched.raw_uri.clone(),
            })
        },
    );
    let seen = seen.expect("unmatched callback invoked");
    assert_eq!(seen.raw_uri, "https://example.com/admin/99?tab=billing");
    assert_eq!(seen.unmatched_path(), Some("/admin/99"));
    assert_eq!(seen.error, DeepLinkError::UnmatchedRoute("/admin/99".into()));
    assert_eq!(
        fallback,
        Some(ClipAwareRoute::OpenInFullApp {
            url: "https://example.com/admin/99?tab=billing".into(),
        })
    );

    // Unsupported host passes `DeepLinkError::UnsupportedHost` and `unmatched_path() == None`.
    let rejected = cfg.match_uri_or_else::<ClipAwareRoute>("https://evil.example/admin/99", |u| {
        assert!(matches!(u.error, DeepLinkError::UnsupportedHost(_)));
        assert_eq!(u.unmatched_path(), None);
        None
    });
    assert_eq!(rejected, None);
}

#[test]
fn router_provider_on_unmatched_deep_link_navigates_and_supports_side_effect_only() {
    // 1. Returning `Some(fallback)` navigates to the "Open in Full App" screen.
    let mem = Arc::new(MemoryLinking::new());
    mem.enqueue_url("https://example.com/settings")
        .expect("enqueue compiled-out route");
    let slots = Arc::new(
        ServiceSlots::builder()
            .set_value(LinkingService::new(Arc::clone(&mem)))
            .build(),
    );
    let cfg = DeepLinkConfig::new().with_universal_host("example.com");

    let observed_route: Rc<RefCell<Option<ClipAwareRoute>>> = Rc::new(RefCell::new(None));
    let observed_unmatched: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let route_sink = Rc::clone(&observed_route);
    let unmatched_sink = Rc::clone(&observed_unmatched);
    let cfg_clone = cfg.clone();

    let mut surface = ReactiveSurface::new(SurfaceId::new(90, 0), move || {
        let route_sink = Rc::clone(&route_sink);
        let unmatched_sink = Rc::clone(&unmatched_sink);
        RouterProvider::new(ClipAwareRoute::Home, move |route: &ClipAwareRoute| {
            *route_sink.borrow_mut() = Some(route.clone());
            Text(route.to_path())
        })
        .with_deep_links(cfg_clone.clone())
        .with_service_slots(Arc::clone(&slots))
        .on_unmatched_deep_link(move |unmatched| {
            unmatched_sink.borrow_mut().push(unmatched.raw_uri.clone());
            unmatched.unmatched_path().map(|_| ClipAwareRoute::OpenInFullApp {
                url: unmatched.raw_uri.clone(),
            })
        })
    });
    let _ = surface.reconcile(FrameId(1));

    assert_eq!(
        observed_unmatched.borrow().as_slice(),
        &["https://example.com/settings".to_owned()]
    );
    assert_eq!(
        *observed_route.borrow(),
        Some(ClipAwareRoute::OpenInFullApp {
            url: "https://example.com/settings".into(),
        })
    );

    // 2. Returning `None` invokes the handler (e.g. to trigger `present_app_clip_overlay`)
    //    without changing the active route.
    let mem2 = Arc::new(MemoryLinking::new());
    mem2.enqueue_url("https://example.com/admin/7")
        .expect("enqueue compiled-out struct route");
    let slots2 = Arc::new(
        ServiceSlots::builder()
            .set_value(LinkingService::new(Arc::clone(&mem2)))
            .build(),
    );
    let route_sink2: Rc<RefCell<Option<ClipAwareRoute>>> = Rc::new(RefCell::new(None));
    let seen_paths: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));
    let r2 = Rc::clone(&route_sink2);
    let p2 = Rc::clone(&seen_paths);

    let mut surface2 = ReactiveSurface::new(SurfaceId::new(91, 0), move || {
        let r2 = Rc::clone(&r2);
        let p2 = Rc::clone(&p2);
        RouterProvider::new(ClipAwareRoute::Home, move |route: &ClipAwareRoute| {
            *r2.borrow_mut() = Some(route.clone());
            Text(route.to_path())
        })
        .with_deep_links(cfg.clone())
        .with_service_slots(Arc::clone(&slots2))
        .on_unmatched_deep_link(move |unmatched| {
            p2.borrow_mut()
                .push(unmatched.unmatched_path().map(str::to_owned));
            None
        })
    });
    let _ = surface2.reconcile(FrameId(1));

    assert_eq!(seen_paths.borrow().as_slice(), &[Some("/admin/7".to_owned())]);
    assert_eq!(*route_sink2.borrow(), Some(ClipAwareRoute::Home));
}
